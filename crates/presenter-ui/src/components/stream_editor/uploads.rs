//! Files of this device on their way into Playback (#1202): one after another,
//! each in pieces, because a film may be larger than one request may be on the way
//! from outside the church.
//!
//! No answer is no refusal: the same is asked again until somebody answers or
//! „Zastaviť“ is pressed. The page names the upload and the server knows how far it
//! is, so nothing is sent from the beginning, except after the server was started
//! anew. An upload that ends without a file is stopped, because the server keeps
//! room for it.

use std::cmp::Ordering;
use std::collections::VecDeque;
use std::future::Future;

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use presenter_api::stream::files::{
    Arrived, BeginUpload, NewUpload, SendPiece, StopUpload, PIECE_BYTES,
};
use presenter_core::words::counted;
use presenter_core::PlaybackPart;
use uuid::Uuid;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, Blob, File};

use crate::api::call::{call, call_within, upload_piece};
use crate::api::ApiError;

const BEGIN_LIMIT_MS: u32 = 15_000;
/// A piece over a slow telephone; and after the last one the server draws the
/// small picture before it answers.
const PIECE_LIMIT_MS: u32 = 120_000;
/// Over a connection on which a whole piece runs out of time.
const SMALLEST_PIECE_BYTES: u64 = 256 * 1024;
const FIRST_PAUSE_MS: u32 = 1_000;
const LONGEST_PAUSE_MS: u32 = 10_000;
/// After so many tries it is no short outage.
const SHORT_OUTAGE_TRIES: u32 = 4;
/// So many times a file is begun when the server does not know its upload.
const MOST_BEGINNINGS: u32 = 3;

/// How far the files are that were chosen, also those that were refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HowFar {
    /// Of them, and the bytes of all.
    files: usize,
    bytes: u64,
    /// Done with.
    files_done: usize,
    bytes_done: u64,
    /// Of the one that is being sent.
    arrived: u64,
    /// So many times in a row nobody answered.
    unheard: u32,
}

impl HowFar {
    pub fn percent(&self) -> u64 {
        let done = (self.bytes_done + self.arrived) * 100;
        done.checked_div(self.bytes).unwrap_or(0).min(100)
    }

    pub fn words(&self) -> String {
        let percent = self.percent();
        match self.unheard {
            0 => {}
            1..=SHORT_OUTAGE_TRIES => {
                return format!("Spojenie vypadlo, skúšam ďalej ({percent} %)");
            }
            _ => {
                return format!(
                    "Server stále neodpovedá, skúšam ďalej ({percent} %). Skontroluj internet, \
                     prípadne sa v novom okne znova prihlás."
                );
            }
        }
        if self.files == 1 {
            return format!("Nahrávam ({percent} %)");
        }
        let nr = (self.files_done + 1).min(self.files);
        format!("Nahrávam {nr} z {} ({percent} %)", self.files)
    }
}

/// The files of one part of an element that are being sent.
#[derive(Clone, Copy)]
pub struct Sending {
    part: PlaybackPart,
    /// Gets the id of each file that is there.
    take: Callback<String>,
    /// `None` when nothing is being sent.
    pub how_far: RwSignal<Option<HowFar>>,
    /// The files that were not taken, each with the reason.
    pub refused: RwSignal<Vec<String>>,
    /// In the whole editor.
    all: RwSignal<usize>,
    queue: StoredValue<VecDeque<File>, LocalStorage>,
    /// Counts up with „Zastaviť“; what an older number sends ends.
    run: StoredValue<u64>,
    /// The piece that is on its way.
    request: StoredValue<Option<AbortController>, LocalStorage>,
    /// So much is sent at once.
    piece_bytes: StoredValue<u64>,
}

enum Failed {
    /// „Zastaviť“
    Stopped,
    /// The server's words, or what stood in the way.
    Refused(ApiError),
    /// The file is gone from the device, or it changed.
    Unreadable,
}

/// Nobody took the request: there is no connection, or whoever stands before the
/// server says that it is away.
fn is_unheard(err: &ApiError) -> bool {
    matches!(err, ApiError::Network(_) | ApiError::Status(500.., _))
}

impl Sending {
    /// `all` counts what is being sent in the editor.
    pub fn new(part: PlaybackPart, all: RwSignal<usize>, take: Callback<String>) -> Self {
        let sending = Self {
            part,
            take,
            how_far: RwSignal::new(None),
            refused: RwSignal::new(Vec::new()),
            all,
            queue: StoredValue::new_local(VecDeque::new()),
            run: StoredValue::new(0),
            request: StoredValue::new_local(None),
            piece_bytes: StoredValue::new(PIECE_BYTES),
        };
        on_cleanup(move || sending.stop());
        sending
    }

    /// Send them after those that are waiting, in the order of their names. The
    /// list has `room` for so many more.
    pub fn add(self, mut files: Vec<File>, room: usize) {
        files.sort_by(|a, b| by_name(&a.name(), &b.name()));
        let waiting = self.how_far.with_untracked(|how_far| {
            let left = |how_far: &HowFar| how_far.files.saturating_sub(how_far.files_done);
            how_far.as_ref().map(left)
        });
        let is_first = waiting.is_none();
        if is_first {
            self.refused.set(Vec::new());
        }
        let left_out = files.split_off(files.len().min(room.saturating_sub(waiting.unwrap_or(0))));
        if !left_out.is_empty() {
            let words = left_out_words(left_out.len());
            self.refused.update(|refused| refused.push(words));
        }
        if files.is_empty() {
            return;
        }
        let bytes: u64 = files.iter().map(size_of).sum();
        self.how_far.update(|how_far| {
            let how_far = how_far.get_or_insert_default();
            how_far.files += files.len();
            how_far.bytes += bytes;
        });
        self.queue.update_value(|queue| queue.extend(files));
        if is_first {
            self.all.update(|all| *all += 1);
            leptos::task::spawn_local(self.send_all(self.run.get_value()));
        }
    }

    /// What is there already stays.
    pub fn stop(self) {
        let _ = self.run.try_update_value(|run| *run += 1);
        let _ = self.queue.try_update_value(VecDeque::clear);
        if let Some(request) = self.request.try_update_value(Option::take).flatten() {
            request.abort();
        }
        self.end();
    }

    fn end(self) {
        let was = self.how_far.try_update(Option::take).flatten();
        if was.is_some() {
            let _ = self.all.try_update(|all| *all = all.saturating_sub(1));
        }
    }

    fn goes_on(self, run: u64) -> bool {
        self.run.try_get_value() == Some(run)
    }

    fn change(self, change: impl FnOnce(&mut HowFar)) {
        let _ = self.how_far.try_update(|how_far| {
            if let Some(how_far) = how_far {
                change(how_far);
            }
        });
    }

    async fn send_all(self, run: u64) {
        while let Some(file) = self.queue.try_update_value(VecDeque::pop_front).flatten() {
            let sent = self.send_file(run, &file).await;
            if !self.goes_on(run) {
                return;
            }
            let name = file.name();
            let why = match sent {
                Ok(id) => {
                    self.take.run(id);
                    None
                }
                Err(Failed::Stopped) => return,
                Err(Failed::Refused(err)) => Some(err.told("nahranie zlyhalo")),
                Err(Failed::Unreadable) => {
                    Some("na tomto zariadení sa už nedá prečítať".to_string())
                }
            };
            if let Some(why) = why {
                leptos::logging::log!("playback: {name} was not taken: {why}");
                self.refused
                    .update(|refused| refused.push(format!("{name}: {why}")));
            }
            self.change(|how_far| {
                how_far.files_done += 1;
                how_far.bytes_done += size_of(&file);
                how_far.arrived = 0;
            });
        }
        self.end();
    }

    async fn send_file(self, run: u64, file: &File) -> Result<String, Failed> {
        let upload = Uuid::new_v4();
        let mut beginnings = 1;
        let sent = loop {
            match self.send_once(run, upload, file).await {
                Err(Failed::Refused(err)) if err.is_not_found() && beginnings < MOST_BEGINNINGS => {
                    beginnings += 1;
                    self.change(|how_far| how_far.arrived = 0);
                }
                sent => break sent,
            }
        };
        if sent.is_err() {
            // The next file does not wait for that.
            leptos::task::spawn_local(async move {
                if let Err(err) = call(StopUpload, upload, ()).await {
                    // The server forgets it by itself after an hour.
                    leptos::logging::log!("playback: an upload was not stopped: {err:?}");
                }
            });
        }
        sent
    }

    async fn send_once(self, run: u64, upload: Uuid, file: &File) -> Result<String, Failed> {
        let new = NewUpload {
            name: file.name(),
            size: size_of(file),
            part: self.part,
        };
        let begin = || call_within(BeginUpload, upload, new.clone(), BEGIN_LIMIT_MS);
        self.until_heard(run, file, begin).await?;
        let mut from = 0;
        loop {
            let rest = part_of(file, from, size_of(file))?;
            let send = || self.send_piece(upload, from, &rest);
            let arrived = self.until_heard(run, &rest, send).await?;
            if let Some(file_id) = arrived.file_id {
                return Ok(file_id);
            }
            from = arrived.bytes;
            self.change(|how_far| how_far.arrived = from);
        }
    }

    /// The next one, from the beginning of `rest`. One that ran out of time is
    /// smaller at the next try, and so are those after it.
    async fn send_piece(self, upload: Uuid, from: u64, rest: &Blob) -> Result<Arrived, ApiError> {
        let bytes = self.piece_bytes.try_get_value().unwrap_or(PIECE_BYTES);
        let piece = rest.slice_with_f64_and_f64(0.0, bytes as f64);
        let piece = piece.map_err(crate::api::js_error)?;
        // One that ran out of time cannot be used again.
        let request = AbortController::new().map_err(crate::api::js_error)?;
        self.request
            .try_update_value(|now| *now = Some(request.clone()));
        let began = js_sys::Date::now();
        let sent = upload_piece(SendPiece, (upload, from), &piece, PIECE_LIMIT_MS, &request).await;
        let ran_out = js_sys::Date::now() - began >= f64::from(PIECE_LIMIT_MS);
        if ran_out && sent.as_ref().is_err_and(is_unheard) {
            let smaller = (bytes / 2).max(SMALLEST_PIECE_BYTES);
            self.piece_bytes.try_update_value(|bytes| *bytes = smaller);
        }
        sent
    }

    /// Asks the same again until there is an answer. `needed` is what of the file
    /// the request has: a file that cannot be read any more sounds the same as a
    /// lost connection.
    async fn until_heard<T, F>(
        self,
        run: u64,
        needed: &Blob,
        ask: impl Fn() -> F,
    ) -> Result<T, Failed>
    where
        F: Future<Output = Result<T, ApiError>>,
    {
        let mut pause = FIRST_PAUSE_MS;
        loop {
            let answer = ask().await;
            if !self.goes_on(run) {
                return Err(Failed::Stopped);
            }
            match answer {
                Err(err) if is_unheard(&err) => {
                    leptos::logging::log!("playback: nobody took a piece of an upload: {err:?}");
                    if !can_be_read(needed).await {
                        return Err(Failed::Unreadable);
                    }
                    self.change(|how_far| how_far.unheard += 1);
                    TimeoutFuture::new(pause).await;
                    if !self.goes_on(run) {
                        return Err(Failed::Stopped);
                    }
                    pause = (pause * 2).min(LONGEST_PAUSE_MS);
                }
                answer => {
                    self.change(|how_far| how_far.unheard = 0);
                    return answer.map_err(Failed::Refused);
                }
            }
        }
    }
}

fn left_out_words(files: usize) -> String {
    let files_text = counted(files, "súbor", "súbory", "súborov");
    let verb = match files {
        2..=4 => "nenahrajú sa",
        _ => "nenahrá sa",
    };
    format!("Zoznam je plný, {verb} {files_text}.")
}

fn size_of(file: &File) -> u64 {
    file.size() as u64
}

/// The browser ends it at the end of the file.
fn part_of(file: &Blob, from: u64, to: u64) -> Result<Blob, Failed> {
    let part = file.slice_with_f64_and_f64(from as f64, to as f64);
    part.map_err(|_| Failed::Unreadable)
}

async fn can_be_read(piece: &Blob) -> bool {
    match part_of(piece, 0, 1) {
        Ok(byte) => JsFuture::from(byte.array_buffer()).await.is_ok(),
        Err(_) => false,
    }
}

/// As a person puts them: `IMG_9` before `IMG_10`, `Prázdny` before `Program`.
fn by_name(a: &str, b: &str) -> Ordering {
    let as_numbers = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&as_numbers, &"numeric".into(), &true.into());
    let slovak = js_sys::Array::of1(&"sk".into());
    let compared = js_sys::JsString::from(a).locale_compare(b, &slovak, &as_numbers);
    compared.cmp(&0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_far_all_the_files_are() {
        let mut how_far = HowFar {
            files: 19,
            bytes: 200,
            files_done: 2,
            bytes_done: 80,
            arrived: 11,
            unheard: 0,
        };
        assert_eq!(how_far.words(), "Nahrávam 3 z 19 (45 %)");
        for tries in [1, 4] {
            how_far.unheard = tries;
            assert_eq!(how_far.words(), "Spojenie vypadlo, skúšam ďalej (45 %)");
        }
        how_far.unheard = 5;
        let words = how_far.words();
        assert!(
            words.starts_with("Server stále neodpovedá, skúšam ďalej (45 %). Skontroluj internet")
        );
        let one = HowFar {
            files: 1,
            bytes: 10,
            ..HowFar::default()
        };
        assert_eq!(one.words(), "Nahrávam (0 %)");
        // Files without a byte are refused by the server, and all is done then.
        assert_eq!(HowFar::default().percent(), 0);
        how_far.arrived = 500;
        assert_eq!(how_far.percent(), 100);
    }

    #[test]
    fn what_a_full_list_leaves_out_is_said_in_good_slovak() {
        let words = |files| left_out_words(files);
        assert_eq!(words(1), "Zoznam je plný, nenahrá sa 1 súbor.");
        assert_eq!(words(3), "Zoznam je plný, nenahrajú sa 3 súbory.");
        assert_eq!(words(5), "Zoznam je plný, nenahrá sa 5 súborov.");
    }

    #[test]
    fn a_proxy_that_does_not_reach_the_server_is_no_refusal() {
        let lost = || gloo_net::Error::GlooError("no answer".to_string());
        assert!(is_unheard(&ApiError::Network(lost())));
        assert!(is_unheard(&ApiError::Status(502, "<html>".into())));
        assert!(is_unheard(&ApiError::Status(524, String::new())));
        assert!(!is_unheard(&ApiError::Status(413, "<html>".into())));
        assert!(!is_unheard(&ApiError::Refused(500, "x".into())));
        assert!(!is_unheard(&ApiError::Refused(422, "x".into())));
        assert!(!is_unheard(&ApiError::Deserialize(lost())));
    }
}
