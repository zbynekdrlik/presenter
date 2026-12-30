//! The uploaded fonts (#778), for every output. Presenter serves them, so a text
//! looks the same in OBS and here. One key takes `.ttf` and `.otf` files; each
//! face of a family can be deleted, but not the last one of a family in which a
//! text is written.

use leptos::prelude::*;
use presenter_api::stream::files::{AddFont, DeleteFont, ListFonts};
use presenter_core::words::counted;
use presenter_core::StreamFont;
use web_sys::File;

use super::file_key::FileKey;
use super::StreamEditorCtx;
use crate::api::call::{call, upload};
use crate::components::icon::{icon, CROSS};
use crate::components::stream::fonts::refresh_font_css;

impl StreamEditorCtx {
    /// The list, and the `@font-face` rules that the page itself draws with.
    pub fn reload_fonts(self) {
        leptos::task::spawn_local(async move {
            match call(ListFonts, (), ()).await {
                Ok(list) => self.fonts.set(list),
                Err(e) => self.talk.failed("Načítanie písiem zlyhalo", &e),
            }
            refresh_font_css().await;
        });
    }

    fn delete_font(self, id: i64, name: String) {
        self.talk.ask(
            format!("Zmazať písmo „{name}“?"),
            "Zmazať",
            move || {
                leptos::task::spawn_local(async move {
                    match call(DeleteFont, id, ()).await {
                        Ok(()) => {
                            self.reload_fonts();
                            self.talk.good("Písmo zmazané.");
                        }
                        Err(e) => self.talk.failed("Zmazanie zlyhalo", &e),
                    }
                });
            },
        );
    }

    /// Each file by itself: one that is no font does not stop the others. The
    /// names of those that were refused stay in `refused`.
    fn add_fonts(self, files: Vec<File>, refused: RwSignal<Vec<String>>, busy: RwSignal<bool>) {
        refused.set(Vec::new());
        busy.set(true);
        leptos::task::spawn_local(async move {
            let mut taken = 0;
            for file in &files {
                match upload(AddFont, (), file).await {
                    Ok(_) => taken += 1,
                    Err(e) => {
                        refused.update(|all| all.push(format!("{}: {}", file.name(), e.why())))
                    }
                }
            }
            busy.set(false);
            if taken > 0 {
                self.reload_fonts();
                let files = counted(taken, "súbor", "súbory", "súborov");
                self.talk.good(format!("Nahraté: {files}."));
            }
        });
    }
}

/// The faces of one family.
#[derive(Clone, PartialEq)]
struct Family {
    name: String,
    /// By weight, the upright one first.
    faces: Vec<StreamFont>,
}

fn families(fonts: &[StreamFont]) -> Vec<Family> {
    let mut families: Vec<Family> = Vec::new();
    for font in fonts {
        match families.iter_mut().find(|one| one.name == font.family) {
            Some(family) => family.faces.push(font.clone()),
            None => families.push(Family {
                name: font.family.clone(),
                faces: vec![font.clone()],
            }),
        }
    }
    families.sort_by_key(|family| family.name.to_lowercase());
    for family in &mut families {
        family.faces.sort_by_key(|face| (face.weight, face.italic));
    }
    families
}

/// #830: a face is called as its maker calls it, „Black Italic 900“, which says
/// itself that it is italic.
fn face_name(face: &StreamFont) -> String {
    match (&face.style_name, face.italic) {
        (Some(style), _) => format!("{style} {}", face.weight),
        (None, true) => format!("{} kurzíva", face.weight),
        (None, false) => face.weight.to_string(),
    }
}

/// Only the family: the browser takes no quotation mark in it.
fn in_family(name: &str) -> String {
    format!("font-family:\"{}\"", name.replace(['"', '\\'], ""))
}

#[component]
pub fn FontPanel(ctx: StreamEditorCtx) -> impl IntoView {
    let refused = RwSignal::new(Vec::<String>::new());
    let busy = RwSignal::new(false);
    let list = Memo::new(move |_| ctx.fonts.with(|fonts| families(fonts)));
    let take = Callback::new(move |files| ctx.add_fonts(files, refused, busy));
    view! {
        <div class="page-of-one" data-role="stream-font-panel">
            <div class="scenes-head">
                <h2>"Nahrané písma"</h2>
                <FileKey
                    label="Nahrať písmo"
                    role="stream-font-upload"
                    accept=".ttf,.otf,font/ttf,font/otf"
                    multiple=true
                    disabled=busy
                    take=take
                />
            </div>
            <p class="hint">
                "Súbory .ttf a .otf. Písmo je potom vo výbere pri každom texte a vyzerá rovnako na každom výstupe."
            </p>
            <Show when=move || !refused.with(Vec::is_empty)>
                <div class="refused" role="alert" data-role="stream-font-error">
                    <p>"Tieto súbory sa nenahrali:"</p>
                    {move || refused.get().into_iter().map(|one| view! { <p>{one}</p> }).collect_view()}
                </div>
            </Show>
            <ul class="families" data-role="stream-font-list">
                {move || list.get().into_iter().map(|family| view! { <FamilyRow ctx=ctx family=family /> }).collect_view()}
            </ul>
            <Show when=move || list.with(Vec::is_empty)>
                <p class="nothing" data-role="stream-font-empty">"Zatiaľ tu nie je žiadne nahraté písmo."</p>
            </Show>
        </div>
    }
}

#[component]
fn FamilyRow(ctx: StreamEditorCtx, family: Family) -> impl IntoView {
    let of_family = in_family(&family.name);
    let title_style = of_family.clone();
    let face = move |face: StreamFont| {
        let name = face_name(&face);
        let whole = format!("{} {name}", face.family);
        let slant = if face.italic { "italic" } else { "normal" };
        let style = format!("{of_family};font-weight:{};font-style:{slant}", face.weight);
        let id = face.id;
        let title = format!("Zmazať {whole}");
        view! {
            <li
                data-role="stream-font-item"
                data-font-id=id.to_string()
                data-font-family=face.family
            >
                <span style=style>{name}</span>
                <button
                    type="button"
                    class="ws-button ws-icon ws-quiet"
                    data-role="stream-font-delete"
                    title=title.clone()
                    aria-label=title
                    on:click=move |_| ctx.delete_font(id, whole.clone())
                >
                    {icon(CROSS)}
                </button>
            </li>
        }
    };
    let name = family.name.clone();
    view! {
        <li class="family" data-role="stream-font-family" data-font-family=family.name>
            <b style=title_style>{name}</b>
            <ul>{family.faces.into_iter().map(face).collect_view()}</ul>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(id: i64, family: &str, weight: u16, italic: bool, style: Option<&str>) -> StreamFont {
        StreamFont {
            id,
            sha256: String::new(),
            original_filename: String::new(),
            family: family.to_string(),
            weight,
            italic,
            format: "ttf".to_string(),
            size_bytes: 1,
            style_name: style.map(str::to_string),
        }
    }

    #[test]
    fn faces_stand_under_their_family_by_weight() {
        let fonts = [
            face(1, "Slávnostné", 400, false, None),
            face(2, "nexa", 900, true, Some("Black Italic")),
            face(3, "nexa", 900, false, Some("Black")),
            face(4, "nexa", 300, false, None),
        ];
        let seen: Vec<_> = families(&fonts)
            .into_iter()
            .map(|family| {
                (
                    family.name,
                    family.faces.iter().map(|face| face.id).collect(),
                )
            })
            .collect();
        let expected: Vec<(String, Vec<i64>)> = vec![
            ("nexa".to_string(), vec![4, 3, 2]),
            ("Slávnostné".to_string(), vec![1]),
        ];
        assert_eq!(seen, expected);
    }

    #[test]
    fn a_face_is_called_by_its_own_style() {
        assert_eq!(
            face_name(&face(1, "nexa", 900, true, Some("Black Italic"))),
            "Black Italic 900"
        );
        assert_eq!(face_name(&face(1, "nexa", 700, true, None)), "700 kurzíva");
        assert_eq!(face_name(&face(1, "nexa", 700, false, None)), "700");
    }
}
