//! Files uploaded straight into Presenter for one part of a Playback element
//! (#1202): they are chosen from the device or dropped here, and make a list that
//! is a value of the element as any other. „Uložiť“ puts it on the stream and
//! „Vrátiť“ takes it back; the files themselves stay on the server meanwhile.
//!
//! What goes on with them ([`Uploads`]) belongs to the form and not to what is just
//! seen of it: files that are on their way arrive also while the folder of Drive is
//! shown, and „Späť“ is there also when the list is empty.

use leptos::prelude::*;
use presenter_core::{PlaybackPart, PLAYBACK_UPLOADED_MAX};

use super::fields::Value;
use super::file_key::FileKey;
use super::playback_fields::role_of;
use super::uploaded::Library;
use super::uploaded_list::UploadedList;
use super::uploads::Sending;
use super::StreamEditorCtx;
use crate::components::icon::{icon, CROSS};
use crate::components::talk::{Talk, Undoable};
use crate::utils::dom_attr::bool_attr;
use crate::utils::file_drop::{brings_files, dropped_files, leaves};

/// An iPhone turns its photographs into JPEG for a field that does not take HEIC.
const PICTURES: &str = "image/jpeg,image/png,image/webp,image/gif,image/avif,image/bmp,\
                        video/mp4,video/quicktime,video/webm,.mov,.mp4";
const SONGS: &str = "audio/*,.mp3,.m4a,.ogg,.opus,.wav,.flac";

/// The uploaded files of one part of the element whose form is open.
#[derive(Clone, Copy)]
pub struct Uploads {
    pub part: PlaybackPart,
    pub list: Value<Vec<String>>,
    pub library: Library,
    sending: Sending,
    talk: Talk,
    /// What „Späť“ would put back into the list.
    taken: StoredValue<Option<Undoable>>,
}

impl Uploads {
    pub fn new(ctx: StreamEditorCtx, part: PlaybackPart, list: Value<Vec<String>>) -> Self {
        let library = Library::of(list.now);
        let take = Callback::new(move |id: String| {
            // It may be one that was lost.
            library.read_again(std::slice::from_ref(&id));
            let mut files = list.now.get_untracked();
            files.push(id);
            list.set.run(files);
        });
        let uploads = Self {
            part,
            list,
            library,
            sending: Sending::new(part, ctx.sending, take),
            talk: ctx.talk,
            taken: StoredValue::new(None),
        };
        // „Vrátiť“ puts the list back and ends what was going on with it.
        Effect::watch(
            move || ctx.restored.get(),
            move |_, _, _| {
                uploads.sending.stop();
                uploads.withdraw_taken();
            },
            false,
        );
        Effect::watch(
            move || ctx.prop_error.with(Option::is_some),
            move |is_refused, _, _| {
                if *is_refused {
                    list.now.with_untracked(|list| library.read_again(list));
                }
            },
            false,
        );
        // „Späť“ would put it into the list of another element.
        on_cleanup(move || uploads.withdraw_taken());
        uploads
    }

    fn add(self, files: Vec<web_sys::File>) {
        let listed = self.list.now.with_untracked(Vec::len);
        self.sending
            .add(files, PLAYBACK_UPLOADED_MAX.saturating_sub(listed));
    }

    /// Something was taken out of the list; `undo` puts it back.
    pub fn say_taken(self, words: String, undo: impl Fn() + Send + Sync + 'static) {
        let undoable = self.talk.undoable(words, undo);
        self.taken.set_value(Some(undoable));
    }

    fn withdraw_taken(self) {
        if let Some(taken) = self.taken.try_update_value(Option::take).flatten() {
            self.talk.withdraw(taken);
        }
    }
}

#[component]
pub fn UploadedFiles(uploads: Uploads) -> impl IntoView {
    let Uploads { part, list, .. } = uploads;
    let is_empty = Memo::new(move |_| list.now.with(Vec::is_empty));
    let is_over = RwSignal::new(false);
    let (label, accept, about) = match part {
        PlaybackPart::Pictures => (
            "Nahrať fotky a videá",
            PICTURES,
            "Z počítača alebo z telefónu: fotky a videá (MP4, MOV, WebM). Hrajú v poradí zoznamu, dookola.",
        ),
        PlaybackPart::Songs => (
            "Nahrať skladby",
            SONGS,
            "MP3, M4A, OGG, WAV alebo FLAC. Hrajú dookola a výmena fotky ich nepreruší. V ukážke ich nepočuť, len na výstupe.",
        ),
    };
    view! {
        <div
            class="uploaded"
            data-role=role_of(part, "drop")
            data-over=move || bool_attr(is_over.get())
            on:dragover=move |ev| {
                if brings_files(&ev) {
                    ev.prevent_default();
                    is_over.set(true);
                }
            }
            on:dragleave=move |ev| {
                if leaves(&ev) {
                    is_over.set(false);
                }
            }
            on:drop=move |ev| {
                if brings_files(&ev) {
                    ev.prevent_default();
                    is_over.set(false);
                    uploads.add(dropped_files(&ev));
                }
            }
        >
            <FileKey
                label=label
                role=role_of(part, "upload")
                accept=accept
                multiple=true
                take=Callback::new(move |files| uploads.add(files))
            />
            <Progress uploads=uploads />
            <Show when=move || is_empty.get()>
                <p class="hint">{about} <span class="with-mouse">" Súbory sem môžeš aj pretiahnuť."</span></p>
            </Show>
            <Show when=move || !is_empty.get()>
                <UploadedList uploads=uploads />
            </Show>
        </div>
    }
}

/// How far the sending is, and what was not taken.
#[component]
pub fn Progress(uploads: Uploads) -> impl IntoView {
    let Uploads { part, sending, .. } = uploads;
    let how_far = sending.how_far;
    let is_sending = Memo::new(move |_| how_far.with(Option::is_some));
    let words = move || {
        how_far.with(|how_far| {
            how_far
                .as_ref()
                .map_or(String::new(), |how_far| how_far.words())
        })
    };
    let percent =
        move || how_far.with(|how_far| how_far.as_ref().map_or(0, |how_far| how_far.percent()));
    let refused = sending.refused;
    view! {
        <Show when=move || is_sending.get()>
            <div class="sending">
                <span data-role=role_of(part, "sending")>{words}</span>
                <button
                    type="button"
                    class="ws-button"
                    data-role=role_of(part, "stop")
                    on:click=move |_| sending.stop()
                >
                    "Zastaviť"
                </button>
                <progress max="100" prop:value=move || percent() as f64 aria-label="Nahrávanie"></progress>
            </div>
        </Show>
        <Show when=move || refused.with(|refused| !refused.is_empty())>
            <div class="not-taken">
                <ul role="alert" data-role=role_of(part, "refused")>
                    {move || refused.get().into_iter().map(|why| view! { <li class="refused">{why}</li> }).collect_view()}
                </ul>
                <button
                    type="button"
                    class="ws-button ws-quiet ws-icon"
                    data-role=role_of(part, "refused-close")
                    aria-label="Zavrieť hlásenie"
                    title="Zavrieť hlásenie"
                    on:click=move |_| refused.set(Vec::new())
                >
                    {icon(CROSS)}
                </button>
            </div>
        </Show>
    }
}
