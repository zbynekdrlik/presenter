//! Files of this device on their way into Playback (#1202): one after another,
//! each in pieces, because a film may be larger than one request may be on the way
//! from outside the church.
//!
//! No answer is no refusal: the same piece is sent again until somebody answers or
//! „Zastaviť“ is pressed. The server knows how far a file is, so nothing is sent
//! from the beginning, except after the server was started anew.

use std::cmp::Ordering;
use std::collections::VecDeque;
use std::future::Future;

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use presenter_api::stream::files::{BeginUpload, NewUpload, SendPiece, StopUpload, PIECE_BYTES};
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
const FIRST_PAUSE_MS: u32 = 1_000;
const LONGEST_PAUSE_MS: u32 = 10_000;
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
    /// Nobody answers.
    waits: bool,
}

impl HowFar {
    pub fn percent(&self) -> u64 {
        let done = (self.bytes_done + self.arrived) * 100;
        done.checked_div(self.bytes).unwrap_or(0).min(100)
    }

    pub fn words(&self) -> String {
        let percent = self.percent();
        if self.waits {
            return format!("Spojenie vypadlo, skúšam ďalej ({percent} %)");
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
    now: StoredValue<Now, LocalStorage>,
}

#[derive(Default)]
struct Now {
    upload: Option<Uuid>,
    request: Option<AbortController>,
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
            now: StoredValue::new_local(Now::default()),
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
            let left_out = counted(left_out.len(), "súbor", "súbory", "súborov");
            let words = format!("Zoznam je plný, nenahrá sa {left_out}.");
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
        let now = self.now.try_update_value(std::mem::take);
        let Some(Now { upload, request }) = now else {
            return;
        };
        if let Some(request) = request {
            request.abort();
        }
        if let Some(upload) = upload {
            leptos::task::spawn_local(async move {
                if let Err(err) = call(StopUpload, upload, ()).await {
                    // It forgets it by itself after an hour.
                    leptos::logging::log!("playback: an upload was not stopped: {err:?}");
                }
            });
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
        let mut beginnings = 1;
        loop {
            let sent = self.send_once(run, file).await;
            self.now.try_update_value(|now| now.upload = None);
            match sent {
                Err(Failed::Refused(err)) if err.is_not_found() && beginnings < MOST_BEGINNINGS => {
                    beginnings += 1;
                    self.change(|how_far| how_far.arrived = 0);
                }
                sent => return sent,
            }
        }
    }

    async fn send_once(self, run: u64, file: &File) -> Result<String, Failed> {
        let new = NewUpload {
            name: file.name(),
            size: size_of(file),
            part: self.part,
        };
        let begin = || call_within(BeginUpload, (), new.clone(), BEGIN_LIMIT_MS);
        let upload = self.until_heard(run, file, begin).await?;
        self.now.update_value(|now| now.upload = Some(upload));
        let mut from = 0;
        loop {
            let piece = part_of(file, from, from + PIECE_BYTES)?;
            let send = || self.send_piece(upload, from, &piece);
            let arrived = self.until_heard(run, &piece, send).await?;
            if let Some(file_id) = arrived.file_id {
                return Ok(file_id);
            }
            from = arrived.bytes;
            self.change(|how_far| how_far.arrived = from);
        }
    }

    async fn send_piece(
        self,
        upload: Uuid,
        from: u64,
        piece: &Blob,
    ) -> Result<presenter_api::stream::files::Arrived, ApiError> {
        // One that ran out of time cannot be used again.
        let request = AbortController::new().map_err(crate::api::js_error)?;
        self.now
            .try_update_value(|now| now.request = Some(request.clone()));
        upload_piece(SendPiece, (upload, from), piece, PIECE_LIMIT_MS, &request).await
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
                    self.change(|how_far| how_far.waits = true);
                    TimeoutFuture::new(pause).await;
                    if !self.goes_on(run) {
                        return Err(Failed::Stopped);
                    }
                    pause = (pause * 2).min(LONGEST_PAUSE_MS);
                }
                answer => {
                    self.change(|how_far| how_far.waits = false);
                    return answer.map_err(Failed::Refused);
                }
            }
        }
    }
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

/// `IMG_9` before `IMG_10`, and capitals as small letters.
fn by_name(a: &str, b: &str) -> Ordering {
    let in_words = words_and_numbers(a).cmp(&words_and_numbers(b));
    in_words.then_with(|| a.cmp(b))
}

/// Of each number how many digits it has, and then the digits: a longer one is
/// larger. A number stands before a word.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Piece {
    Number(usize, String),
    Word(String),
}

fn words_and_numbers(name: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut rest = name;
    while let Some(first) = rest.chars().next() {
        let is_number = first.is_ascii_digit();
        let end = rest.find(|c: char| c.is_ascii_digit() != is_number);
        let (piece, after) = rest.split_at(end.unwrap_or(rest.len()));
        pieces.push(if is_number {
            let digits = piece.trim_start_matches('0');
            Piece::Number(digits.len(), digits.to_string())
        } else {
            Piece::Word(piece.to_lowercase())
        });
        rest = after;
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_come_in_the_order_a_person_would_put_them() {
        let mut names = vec![
            "IMG_10.jpg",
            "img_9.jpg",
            "10.png",
            "IMG_9 (2).jpg",
            "09.png",
            "Úvod.jpg",
            "9.png",
            "IMG_00011.jpg",
        ];
        names.sort_by(|a, b| by_name(a, b));
        assert_eq!(
            names,
            [
                "09.png",
                "9.png",
                "10.png",
                "IMG_9 (2).jpg",
                "img_9.jpg",
                "IMG_10.jpg",
                "IMG_00011.jpg",
                "Úvod.jpg"
            ]
        );
    }

    #[test]
    fn it_says_how_far_all_the_files_are() {
        let mut how_far = HowFar {
            files: 19,
            bytes: 200,
            files_done: 2,
            bytes_done: 80,
            arrived: 11,
            waits: false,
        };
        assert_eq!(how_far.words(), "Nahrávam 3 z 19 (45 %)");
        how_far.waits = true;
        assert_eq!(how_far.words(), "Spojenie vypadlo, skúšam ďalej (45 %)");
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
